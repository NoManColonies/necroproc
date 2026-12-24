//! The setting page's render tests: the hover's cyan pair, the
//! selector pane's geometry (the bar, the anchor, the marks, the
//! pane's legs), and the buffer's scan — the paint's own pins.

use ratatui::layout::Rect;

use super::*;

/// THE HOVER'S PAIR: the hovered row speaks the cyan `>` `<` (the
/// dialogs' own sight) — the pair wins the walked row's gutter on
/// coincide, the yellow returning when the pointer leaves.
#[test]
fn the_hover_wraps_the_row_in_the_cyan_pair() {
    let mut p = page();
    let area = Rect::new(0, 0, 80, 24);
    let mut hits = Vec::new();
    let mut rows = Vec::new();
    let mut opts = Vec::new();

    // THE HOVER, ELSEWHERE: the light row wrapped — the cyan `>` in
    // the gutter, the cyan `<` hugging the value's tail.
    let mut buf = ratatui::buffer::Buffer::empty(area);
    p.render(
        &mut buf,
        area,
        theme::ModeState::Dark,
        None,
        Some(crate::tui::setting::LIGHT_ROW),
        None,
        false,
        &mut hits,
        &mut rows,
        &mut opts,
    );
    let (lx, ly) = find(&buf, "theme light: ").expect("the light row painted");
    let head = &buf[(lx - 2, ly)];
    assert_eq!(head.symbol(), ">", "the pair's head in the gutter");
    assert_eq!(head.style().fg, Some(theme::working()), "the head cyan");
    let (vx, vy) = find(&buf, "dracula-light").expect("the value painted");
    let tail = &buf[(vx + "dracula-light".len() as u16 + 1, vy)];
    assert_eq!(tail.symbol(), "<", "the pair's tail hugs the value");
    assert_eq!(tail.style().fg, Some(theme::working()), "the tail cyan");

    // THE COINCIDE: the walked row's yellow yields — the pair wins
    // the gutter until the mouse leaves.
    tap(&mut p, KeyCode::Down);
    tap(&mut p, KeyCode::Down);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    p.render(
        &mut buf,
        area,
        theme::ModeState::Dark,
        None,
        Some(crate::tui::setting::LIGHT_ROW),
        None,
        false,
        &mut hits,
        &mut rows,
        &mut opts,
    );
    let (lx, ly) = find(&buf, "theme light: ").expect("the light row painted");
    let head = &buf[(lx - 2, ly)];
    assert_eq!(head.style().fg, Some(theme::working()), "the pair wins");
    assert_ne!(head.style().fg, Some(theme::caret()), "the yellow yields");

    // THE DEPARTURE: the pointer off the walked row — the caret's
    // yellow returns, the plain rows gutter bare.
    let mut buf = ratatui::buffer::Buffer::empty(area);
    p.render(
        &mut buf,
        area,
        theme::ModeState::Dark,
        None,
        Some(crate::tui::setting::INTRO_ROW),
        None,
        false,
        &mut hits,
        &mut rows,
        &mut opts,
    );
    let (lx, ly) = find(&buf, "theme light: ").expect("the light row painted");
    let head = &buf[(lx - 2, ly)];
    assert_eq!(head.style().fg, Some(theme::caret()), "the yellow back");
    // A plain (unhovered, unwalked) row wears no gutter at all.
    let (rx, ry) = find(&buf, "ring capacity: ").expect("the ring row painted");
    assert_eq!(buf[(rx - 2, ry)].symbol(), " ", "the bare row's air");
}

/// THE PANE'S GEOMETRY: right of the config block — the `│` bar in
/// the dim face, the options the selectable list anchored to the
/// field's own row, the walked option the yellow gutter, the current
/// choice the filled disk, the hovered option the cyan pair, the
/// pane's legs in the footer.
#[test]
fn the_selector_pane_renders_right_of_config() {
    let mut p = page();
    tap(&mut p, KeyCode::Down);
    tap(&mut p, KeyCode::Down); // the light row
    tap(&mut p, KeyCode::Char(' ')); // the pane opens, seated
    let area = Rect::new(0, 0, 80, 24);
    let mut hits = Vec::new();
    let mut rows = Vec::new();
    let mut opts = Vec::new();

    let mut buf = ratatui::buffer::Buffer::empty(area);
    p.render(
        &mut buf,
        area,
        theme::ModeState::Dark,
        None,
        None,
        None,
        false,
        &mut hits,
        &mut rows,
        &mut opts,
    );

    // THE ANCHOR: the field's own row carries the pane's FIRST
    // option — the roster's second option one row down (its name
    // unique to the pane), its gutter marking the pane's columns,
    // the seated dracula-light beside the field's words.
    crate::tui::assert_bold_circles(&buf);
    let (_lx, ly) = find(&buf, "theme light: ").expect("the field row painted");
    let (nx, ny) = find(&buf, "gruvbox-light").expect("the next option painted");
    assert_eq!(
        ny,
        ly + 1,
        "the options one per row, the first at the field"
    );
    assert_eq!(buf[(nx, ny - 1)].symbol(), "d", "the seated option's name");
    assert_eq!(
        buf[(nx - 4, ny - 1)].symbol(),
        ">",
        "the walked option's mark in the gutter"
    );
    assert_eq!(
        buf[(nx - 2, ny - 1)].symbol(),
        "●",
        "the current choice filled"
    );

    // THE BAR: the dim `│` two cells before the option's gutter.
    let bar = &buf[(nx - 6, ny)];
    assert_eq!(bar.symbol(), "\u{2502}", "the bar between the panes");
    assert!(
        bar.style()
            .add_modifier
            .contains(ratatui::style::Modifier::DIM),
        "the bar in the dim face"
    );

    // THE WALKED MARK'S FACE: yellow on the seated option; the next
    // option the hollow disk, its gutter bare.
    assert_eq!(
        buf[(nx - 4, ny - 1)].style().fg,
        Some(theme::caret()),
        "the mark yellow"
    );
    assert_eq!(buf[(nx - 2, ny)].symbol(), "○", "the others hollow");
    assert_eq!(buf[(nx - 4, ny)].symbol(), " ", "the unwalked gutter bare");

    // THE OPTION'S HOVER: the cyan pair on the hovered option — the
    // head winning the gutter, the tail hugging the name.
    let mut buf = ratatui::buffer::Buffer::empty(area);
    p.render(
        &mut buf,
        area,
        theme::ModeState::Dark,
        None,
        None,
        Some(1),
        false,
        &mut hits,
        &mut rows,
        &mut opts,
    );
    crate::tui::assert_bold_circles(&buf);
    let (nx, ny) = find(&buf, "gruvbox-light").expect("the hovered option");
    let head = &buf[(nx - 4, ny)];
    assert_eq!(head.style().fg, Some(theme::working()), "the head cyan");
    let tail = &buf[(nx + "gruvbox-light".len() as u16 + 1, ny)];
    assert_eq!(tail.symbol(), "<", "the tail hugs");
    assert_eq!(tail.style().fg, Some(theme::working()), "the tail cyan");

    // THE FOOTER: the pane's own legs speak while it stands — and
    // the closed page's legs return at the fold.
    assert!(find(&buf, "space pick").is_some(), "the pane's pick leg");
    assert!(find(&buf, "esc close").is_some(), "the pane's close leg");
    tap(&mut p, KeyCode::Esc);
    let mut buf = ratatui::buffer::Buffer::empty(area);
    p.render(
        &mut buf,
        area,
        theme::ModeState::Dark,
        None,
        None,
        None,
        false,
        &mut hits,
        &mut rows,
        &mut opts,
    );
    assert!(find(&buf, "space interact").is_some(), "the row legs back");
    assert!(find(&buf, "space pick").is_none(), "the pane's legs gone");
}

/// THE PANE'S BREATH AND THE THEME PICK: the walked option speaks
/// the frame's palette while the pane stands on a theme field, the
/// draft's word returning at the close — and the pick stamping the
/// draft, the breath following the stamp.
#[test]
fn the_pane_breathes_the_walked_option_and_the_pick_stamps() {
    let mut p = page();
    let roster = theme::roster_names(theme::Mode::Light);
    tap(&mut p, KeyCode::Down);
    tap(&mut p, KeyCode::Down); // the light row
    assert_eq!(
        p.preview_palette(),
        Some(theme::palette_of(theme::Mode::Light, p.draft().light)),
        "the row's own breath"
    );

    // The pane opens seated on the draft's word — the breath keeps
    // speaking it, then follows the walked option.
    tap(&mut p, KeyCode::Char(' '));
    assert_eq!(
        p.preview_palette(),
        Some(theme::palette_of(theme::Mode::Light, roster[0])),
        "the seated option's breath"
    );
    tap(&mut p, KeyCode::Down);
    tap(&mut p, KeyCode::Down);
    assert_eq!(
        p.preview_palette(),
        Some(theme::palette_of(theme::Mode::Light, roster[2])),
        "the walked option's breath"
    );

    // THE PICK: the draft stamps the walked word — the pane folds,
    // the breath reads the stamped draft (the cursor still on the
    // field's row).
    let (_, prose, r#move) = tap(&mut p, KeyCode::Char(' '));
    assert!(
        prose.is_none() && r#move.is_none(),
        "the theme pick in place"
    );
    assert_eq!(p.draft().light, roster[2], "the pick's ink");
    assert_eq!(p.selector_seat(), None, "the pane folded");
    assert_eq!(
        p.preview_palette(),
        Some(theme::palette_of(theme::Mode::Light, roster[2])),
        "the breath follows the stamp"
    );
}

/// THE SAVE, ALWAYS: enter folds a standing pane and rises the
/// save's glass — the pane's focus never rewrites the law.
#[test]
fn enter_still_saves_while_the_pane_stands() {
    let mut p = page();
    for _ in 0..4 {
        tap(&mut p, KeyCode::Down); // the mode row
    }
    tap(&mut p, KeyCode::Char(' ')); // the pane opens
    assert!(p.selector_seat().is_some());
    let (glass, _, r#move) = tap(&mut p, KeyCode::Enter);
    assert!(
        matches!(
            glass,
            Some(Kind::Confirm {
                action: ConfirmAction::SaveSetting { .. },
                ..
            })
        ),
        "the save's glass rose"
    );
    assert!(r#move.is_none(), "enter never picks");
    assert_eq!(p.selector_seat(), None, "the pane folded at the glass");
}

/// The buffer's scan: the needle's first home, the cells read row by
/// row.
fn find(buf: &ratatui::buffer::Buffer, needle: &str) -> Option<(u16, u16)> {
    find_after(buf, 0, 0, needle)
}

/// The scan from an address — the search starting at (x, y), the
/// rows walking downward.
fn find_after(buf: &ratatui::buffer::Buffer, x: u16, y: u16, needle: &str) -> Option<(u16, u16)> {
    let (width, height) = (buf.area.width, buf.area.height);
    for row in y..height {
        let start = if row == y { x } else { 0 };
        for col in start..width {
            let mut hit = true;
            for (offset, expect) in needle.chars().enumerate() {
                let cx = col + offset as u16;
                if cx >= width || buf[(cx, row)].symbol() != expect.to_string() {
                    hit = false;
                    break;
                }
            }
            if hit {
                return Some((col, row));
            }
        }
    }
    None
}
