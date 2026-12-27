//! The keybind catalog's pins: the listing IS the law — each page's
//! sections and rows pinned byte-for-byte (the static catalog's own
//! words, the page's one key column and all), the rows speaking the
//! hint template's face, and the separator's flanked shape pinned at
//! the cells.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Modifier;
use ratatui::style::Style;

use super::Kind;
use super::field::field_frame;
use crate::tui::driver::Tab;

/// The row's plain words — the spans' text, concatenated (the
/// byte-for-byte face of one catalog row).
fn words(line: &ratatui::text::Line<'static>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

/// THE DASHBOARD'S LISTING: the four surfaces and their rows, in
/// order, byte-for-byte — the words the glass paints, unpinned from
/// the live hint machinery (the canonical list is unconditional, the
/// user's settled sentences). The page's ONE key column: the widest
/// key (`tab/←/→`, 7 cells) opens it, every key left-aligned inside,
/// the actions meeting at the shared eighth cell; the H/L rows ride
/// beside the tab family in the global section.
#[test]
fn the_dashboard_catalog_speaks_its_surfaces_byte_for_byte() {
    let kind = Kind::hints(Tab::Dashboard);
    let Kind::Hints { sections, .. } = kind else {
        panic!("the dashboard raises the catalog");
    };
    let painted: Vec<Vec<String>> = sections
        .iter()
        .map(|section| {
            let mut lines = vec![section.header.to_owned()];
            lines.extend(section.rows.iter().map(words));
            lines
        })
        .collect();
    assert_eq!(
        painted,
        vec![
            vec![
                "Dashboard",
                "q       Quit application (leave daemon continue running)",
                "tab/←/→ Cycle through panels",
                "H       Previous tab",
                "L       Next tab",
                "4       Open the setting page",
                "0       Toggle light/dark mode",
                "R       Revive crashed processes",
                "s       Shutdown daemon",
                "c       Rescan config files for changes",
                "?       Open this dialog",
            ],
            vec![
                "Categories",
                "↑/↓     Select category",
                "p       Pin processes under this category",
                "P       Unpin processes under this category"
            ],
            vec![
                "Tree",
                "↑/↓     Scroll the viewport",
                "r       Refresh finished tasks"
            ],
            vec![
                "Table",
                "↑/↓     Select process",
                "/       Search for process",
                "enter   Open context menu",
                "p       Pin/unpin the selected process",
                "r       Restart the selected process",
                "space   Open preset selector for the selected process",
            ],
        ],
        "the dashboard's listing is the law"
    );
}

/// THE MONITOR'S LISTING: the two surfaces and their rows,
/// byte-for-byte — the canonical, unconditional words (the footers
/// keep their state gates; the catalog speaks every keybind whole).
/// The page's ONE key column: the widest key (`space`, 5 cells)
/// opens it, the actions meeting at the shared sixth cell; the H/L
/// rows ride beside the tab row in the global section.
#[test]
fn the_monitor_catalog_speaks_its_surfaces_byte_for_byte() {
    let kind = Kind::hints(Tab::Monitor);
    let Kind::Hints { sections, .. } = kind else {
        panic!("the monitor raises the catalog");
    };
    let painted: Vec<Vec<String>> = sections
        .iter()
        .map(|section| {
            let mut lines = vec![section.header.to_owned()];
            lines.extend(section.rows.iter().map(words));
            lines
        })
        .collect();
    assert_eq!(
        painted,
        vec![
            vec![
                "Monitor",
                "q     Quit application (leave daemon continue running)",
                "tab   Open process selector dialog",
                "H     Previous tab",
                "L     Next tab",
                "4     Open the setting page",
                "0     Toggle light/dark mode",
                "R     Revive crashed processes",
                "z     Freeze output panel at current scrollback position",
                "s     Shutdown daemon",
                "c     Rescan config files for changes",
                "g     Open category selector dialog",
                "?     Open this dialog",
            ],
            vec![
                "Output",
                "space Open preset selector dialog for this process",
                "p     Pin/unpin this process",
                "r     Restart this process",
                "/     Search the scrollback",
                "↑/↓   Scroll through this process output",
                "G     Bring scrollback position back to live tail",
            ],
        ],
        "the monitor's listing is the law"
    );
}

/// THE ROWS' FACE: the key white with its column padding riding the
/// same span, the action dim behind it — the hint template's own
/// unhovered leg, the catalog speaking the same voice the footers do
/// (the footers' legs just carry no padding: their rows are inline).
#[test]
fn the_catalog_rows_speak_the_hints_own_face() {
    let kind = Kind::hints(Tab::Dashboard);
    let Kind::Hints { sections, .. } = kind else {
        panic!("the dashboard raises the catalog");
    };
    let row = &sections[0].rows[0];
    let key = &row.spans[0];
    assert_eq!(
        key.content.as_ref(),
        "q      ",
        "the key's word leads, the column's padding riding its span"
    );
    assert_eq!(
        key.style.fg,
        Some(crate::tui::theme::key()),
        "the key keeps its white"
    );
    let action = &row.spans[1];
    assert_eq!(
        action.content.as_ref(),
        " Quit application (leave daemon continue running)",
        "the action follows"
    );
    assert!(
        action.style.add_modifier.contains(Modifier::DIM),
        "the action recedes dim"
    );
    assert_eq!(
        action.style.fg, None,
        "the action keeps no color of its own"
    );
}

/// THE SEPARATOR'S SHAPE: the header flanked by the dialog border's
/// own rail — `── header ──`, one air each side — indented to the
/// page's shared action column (the key column's edge), the whole
/// word the theme's primary voice. Never a fill: the rule no longer
/// pads the remaining width.
#[test]
fn the_separator_flanks_the_header_at_the_action_column() {
    // The dashboard's indent: the key column's 7 cells + the joining
    // air = the eighth cell, where every action stands.
    let line = super::super::render::separator_line("Table", 8);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(
        text, "        ── Table ──",
        "the indent rides, the word flanked one air each side"
    );
    let word = &line.spans[1];
    assert_eq!(
        word.style.fg,
        Some(crate::tui::theme::brand()),
        "the separator speaks the theme's primary"
    );
    assert_eq!(
        line.spans[0].style,
        Style::new(),
        "the indent keeps no style of its own"
    );

    // No indent: the word sits at the glass's own edge, same shape.
    let line = super::super::render::separator_line("Tree", 0);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, "── Tree ──", "the flanked word, unindented");
}

/// THE GLASS'S WIDE FACE: the catalog is documentation — its glass
/// rides a QUARTER OF THE SCREEN's width as the floor (the words
/// breathing wider than their longest row), the content's own floors
/// (the corner hint's, the title's) holding beneath it, the screen
/// capping it. The separators never measure — short flanked words
/// beside the rows.
#[test]
fn the_catalogs_glass_takes_a_quarter_of_the_screen() {
    // 240 cols: the quarter (60) out-measures the content's own
    // floor (the widest sentence row's 56) — the wide face wins, the
    // words breathing wider than their longest row.
    let mut kind = Kind::hints(Tab::Monitor);
    let terminal = &mut Terminal::new(TestBackend::new(240, 30)).expect("the test terminal");
    let _ = field_frame(&mut kind, terminal);
    let glass = *kind.modal_glass().expect("the render seats the glass");
    assert_eq!(
        glass.width, 60,
        "the quarter-screen floor: 240 cols → 60 wide"
    );

    // A screen narrower than the words: the content keeps its own
    // floor — the glass fits its rows, never clipping them.
    let mut kind = Kind::hints(Tab::Monitor);
    let terminal = &mut Terminal::new(TestBackend::new(40, 30)).expect("the test terminal");
    let _ = field_frame(&mut kind, terminal);
    let glass = *kind.modal_glass().expect("the render seats the glass");
    assert!(
        glass.width > 10 && glass.width <= 40,
        "the narrow screen holds the words whole: {} wide",
        glass.width
    );
}

/// THE GLASS'S OPEN: each page raises its OWN listing — the active
/// tab choosing the sections the glass paints.
#[test]
fn the_catalog_opens_on_the_active_pages_listing() {
    let dashboard = Kind::hints(Tab::Dashboard);
    let monitor_kind = Kind::hints(Tab::Monitor);
    let Kind::Hints { sections, .. } = monitor_kind else {
        panic!("the monitor raises the catalog");
    };
    assert_eq!(
        sections[0].header, "Monitor",
        "the monitor page opens on its own listing"
    );
    let Kind::Hints { sections, .. } = dashboard else {
        panic!("the dashboard raises the catalog");
    };
    assert_eq!(
        sections[0].header, "Dashboard",
        "the dashboard page opens on its own listing"
    );
}

/// THE CAPPED HEIGHT LAW ON HINTS: Dashboard's 25-row catalog caps at
/// 20 cells (18 inner rows) on a 40-row screen, advertises `↑/↓
/// scroll · esc close`, and scrolling down reveals the bottom rows;
/// Monitor's catalog also scrolls at the cap and on a 12-row screen.
#[test]
fn the_catalog_caps_at_twenty_and_scrolls_when_overflowing() {
    let mut terminal = Terminal::new(TestBackend::new(100, 40)).expect("tall terminal");

    // Dashboard catalog: 25 body rows → capped at 20 (18 inner rows),
    // overflowing → `↑/↓ scroll · esc close`.
    let mut dash = Kind::hints(Tab::Dashboard);
    let buf0 = field_frame(&mut dash, &mut terminal);
    let glass = *dash.modal_glass().expect("glass recorded");
    assert_eq!(buf0[(glass.right() - 1, glass.y)].symbol(), "\u{2512}");
    assert_eq!(
        glass.height,
        crate::tui::modal::DIALOG_MAX_HEIGHT,
        "25-row dashboard catalog caps at 20"
    );
    let bottom_0: String = (0..buf0.area.width)
        .map(|x| buf0[(x, glass.y + glass.height - 1)].symbol())
        .collect();
    assert!(
        bottom_0.contains("↑/↓ scroll · esc close"),
        "overflowing dashboard catalog advertises scroll: {bottom_0:?}"
    );
    let text_0: String = (0..buf0.area.height)
        .map(|y| {
            (0..buf0.area.width)
                .map(|x| buf0[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !text_0.contains("Open preset selector for the selected process"),
        "bottom row hidden at scroll 0"
    );

    // Scroll down to tail: bottom row becomes visible, over-scroll clamps to 25 - 18 = 7.
    dash.scroll_down(999);
    let buf_tail = field_frame(&mut dash, &mut terminal);
    assert_eq!(
        buf_tail[(glass.right() - 1, glass.bottom() - 1)].symbol(),
        "\u{251a}"
    );
    let Kind::Hints { scroll, .. } = &dash else {
        panic!("hints");
    };
    assert_eq!(*scroll, 7, "scroll clamps to the catalog's own tail");
    let text_tail: String = (0..buf_tail.area.height)
        .map(|y| {
            (0..buf_tail.area.width)
                .map(|x| buf_tail[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text_tail.contains("Open preset selector for the selected process"),
        "scrolling down reveals the bottom row"
    );

    // Monitor catalog: 22 body rows → the cap holds the glass at the
    // ceiling and the scroll leg speaks.
    let mut mon = Kind::hints(Tab::Monitor);
    let buf_mon = field_frame(&mut mon, &mut terminal);
    let glass = *mon.modal_glass().expect("glass recorded");
    assert_eq!(glass.height, 20, "the cap: 21 budget rows + 2 borders");
    let bottom_mon: String = (0..buf_mon.area.width)
        .map(|x| buf_mon[(x, glass.y + glass.height - 1)].symbol())
        .collect();
    assert!(
        bottom_mon.contains("↑/↓ scroll · esc close"),
        "overflowing monitor catalog advertises scroll: {bottom_mon:?}"
    );

    // Monitor catalog on short 12-row screen: clamps to 12 and overflows.
    let mut short = Terminal::new(TestBackend::new(100, 12)).expect("short terminal");
    let buf_short = field_frame(&mut mon, &mut short);
    let glass = *mon.modal_glass().expect("glass recorded");
    assert_eq!(glass.height, 12, "clamps to area.height when < 20");
    let bottom_short: String = (0..buf_short.area.width)
        .map(|x| buf_short[(x, glass.y + glass.height - 1)].symbol())
        .collect();
    assert!(
        bottom_short.contains("↑/↓ scroll · esc close"),
        "short-screen monitor catalog advertises scroll: {bottom_short:?}"
    );
}
