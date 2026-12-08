use super::*;

/// THE END-ANCHOR PIN: a detached window's content stands
/// still while lines land beneath it — the offset grows by
/// exactly the rows the new lines added, the glass body is
/// unchanged, the newest line stays below the window, and `G`
/// releases the seat back to the tail. Render-path proof via
/// TestBackend: the frames are compared, never predicted.
#[test]
fn the_detached_diary_holds_its_content_while_lines_land() {
    let tee = RingTee::new(100);
    let mut kind = Kind::logs(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..25 {
            writeln!(writer, "line {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    // The open frame: the ledger advances to the ring's present
    // (25 lines seen) — from here the pin has something to hold.
    rows_of(&mut kind, &mut terminal);

    // Three rows up from the live edge — mid-ring, where the CLAMP
    // holds nothing: the pin alone must hold the window.
    kind.scroll_up(3);
    let pinned = rows_of(&mut kind, &mut terminal);
    assert!(
        pinned[1].contains("· ↑3 "),
        "the seat names its distance: {:?}",
        pinned[1]
    );

    // Five lines land while detached: the body holds, the seat's
    // distance grows by the rows they added (five one-row lines),
    // and the newest line stays below the window.
    {
        let mut writer = tee.make_writer();
        for i in 25..30 {
            writeln!(writer, "line {i:02}").expect("the ring accepts the line");
        }
    }
    let still = rows_of(&mut kind, &mut terminal);
    assert!(
        pinned[1].contains("· ↑3 ") && still[1].contains("· ↑8 "),
        "the seat grew by exactly the landed rows: {:?} → {:?}",
        pinned[1],
        still[1]
    );
    assert_eq!(
        &pinned[2..21] as &[String],
        &still[2..21],
        "the window's content stood still"
    );
    assert!(
        still[2..21].iter().all(|row| !row.contains("line 29")),
        "the newest line stayed below the window"
    );

    // `G` releases the seat: the tail returns and the newest line
    // surfaces without a reopen.
    kind.diary_live();
    let live = rows_of(&mut kind, &mut terminal);
    assert!(
        !live[1].contains("· ↑"),
        "the released seat wears no marker: {:?}",
        live[1]
    );
    assert!(
        live[2..21].iter().any(|row| row.contains("line 29")),
        "the live tail follows again"
    );
}

/// The seat clamps at BOTH ends: over-scrolling up seats the
/// window on the first rows (the oldest line surfaces, the title
/// names the whole retained depth), over-scrolling down releases
/// to the live tail, and a down-scroll at the live edge stays
/// there (saturating — no underflow, no wrap).
#[test]
fn the_diary_scroll_clamps_at_the_oldest_row_and_the_live_edge() {
    let tee = RingTee::new(100);
    let mut kind = Kind::logs(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..30 {
            writeln!(writer, "row {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");

    kind.scroll_up(1000);
    let top = rows_of(&mut kind, &mut terminal);
    assert!(
        top[2..21].iter().any(|row| row.contains("row 00")),
        "the oldest retained row is the window's top"
    );
    assert!(
        top[1].contains("· ↑11 "),
        "the clamp IS the retained depth: 30 rows − 19: {:?}",
        top[1]
    );

    kind.scroll_down(1000);
    let live = rows_of(&mut kind, &mut terminal);
    assert!(
        live[2..21].iter().any(|row| row.contains("row 29")),
        "the live edge seats on the newest line"
    );
    assert!(
        !live[1].contains("· ↑"),
        "the live edge wears no marker: {:?}",
        live[1]
    );

    kind.scroll_down(4);
    let steady = rows_of(&mut kind, &mut terminal);
    assert_eq!(&live[2..21] as &[String], &steady[2..21]);
    assert_eq!(live[1], steady[1]);
}

/// The page step is a glassful (the settled view), and the pin
/// cooperates with the clamp: a page past the retained depth
/// lands ON the clamp, scrolled distance holds across new lines,
/// and a page down past the live edge saturates there.
#[test]
fn the_diary_pages_by_the_glass_and_titles_the_distance() {
    let tee = RingTee::new(100);
    let mut kind = Kind::logs(tee.clone());
    {
        let mut writer = tee.make_writer();
        for i in 0..30 {
            writeln!(writer, "row {i:02}").expect("the ring accepts the line");
        }
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    rows_of(&mut kind, &mut terminal); // the open frame: settles view = 19

    // One page: 19 rows demanded, but the retained depth is 11 —
    // the clamp seats the window on the first rows.
    kind.page_up();
    let paged = rows_of(&mut kind, &mut terminal);
    assert!(
        paged[1].contains("· ↑11 "),
        "a page past the depth lands on the clamp: {:?}",
        paged[1]
    );

    // Three rows down, then two lines land: the body holds and
    // the seat grows by exactly those rows (8 → 10).
    kind.scroll_down(3);
    let held = rows_of(&mut kind, &mut terminal);
    assert!(held[1].contains("· ↑8 "), "{:?}", held[1]);
    {
        let mut writer = tee.make_writer();
        writeln!(writer, "row 30").expect("the ring accepts the line");
        writeln!(writer, "row 31").expect("the ring accepts the line");
    }
    let still = rows_of(&mut kind, &mut terminal);
    assert_eq!(
        &held[2..21] as &[String],
        &still[2..21],
        "the pin holds a scrolled window too"
    );
    assert!(
        still[1].contains("· ↑10 "),
        "the seat grew by the landed rows: {:?}",
        still[1]
    );

    // A page down past the live edge saturates there.
    kind.page_down();
    let live = rows_of(&mut kind, &mut terminal);
    assert!(
        !live[1].contains("· ↑"),
        "the page down released the seat: {:?}",
        live[1]
    );
    assert!(
        live[2..21].iter().any(|row| row.contains("row 31")),
        "the live tail shows the newest line"
    );
}

/// The log modal's glass (the ruling): NEAR-FULL CENTERED —
/// ~90% of the window (72×21 of 80×24 at integer math), the
/// ` logging (capacity N) ` title the old pane wore riding
/// the top border, and the world outside the glass untouched (the
/// strip row still shows above it).
#[test]
fn the_log_modal_glass_is_nearly_the_whole_window_and_centered() {
    let mut kind = Kind::logs(RingTee::new(8));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = frame.buffer;

    // The title rides the top border row — the glass top is
    // (24 − 21) / 2 = 1 row down, the glass left (80 − 72) / 2 =
    // 4 columns in.
    assert_eq!(screen[(4, 1)].symbol(), "╓");
    assert_eq!(screen[(75, 1)].symbol(), "╖");
    let title: String = (5..75)
        .map(|x| screen[(x, 1)].symbol())
        .collect::<Vec<_>>()
        .join("");
    assert!(
        title.contains(" logging (capacity 8) "),
        "the pane's old title rides the modal: {title:?}"
    );
    // The world above the glass survives: the strip row is clear
    // of the overlay (nothing rendered there in this bare test).
    assert_eq!(screen[(40, 0)].symbol(), " ");
}

/// THE DIARY EARNS ITS HINT: the glass's bottom border's right
/// corner names the diary's own keys in the house template's face —
/// key white, action dim, separator dim — and NOTHING else: the
/// wheel and the toggle (`L`) stay unadvertised, like every other
/// glass's surplus keys.
#[test]
fn the_diary_glass_names_its_keys_at_the_bottom_right() {
    let tee = RingTee::new(100);
    let mut kind = Kind::logs(tee.clone());
    {
        let mut writer = tee.make_writer();
        writeln!(writer, "row 00").expect("the ring accepts the line");
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("the test terminal");
    let frame = terminal
        .draw(|frame| {
            kind.render(
                frame,
                frame.area(),
                &[],
                &crate::tui::progress::Face {
                    glyphs: &Glyphs::ASCII,
                    throb: 0,
                },
                None,
                &mut Vec::new(),
            )
        })
        .expect("the modal renders");
    let screen = &frame.buffer;

    // The glass: 72×21 at (4,1) — the bottom border is row 21.
    assert_eq!(screen[(4, 21)].symbol(), "╙");
    assert_eq!(screen[(75, 21)].symbol(), "╜");
    let row: String = (0..screen.area.width)
        .map(|x| screen[(x, 21)].symbol())
        .collect();
    assert!(
        row.trim_end().ends_with("scroll · esc close ╜"),
        "the hint rides the right corner: {row:?}"
    );

    // The template's own face on the cells: the scroll's key white,
    // its action dim.
    let at = row.find("↑/↓ scroll").expect("the scroll leg");
    let x = row[..at].chars().count() as u16;
    assert_eq!(
        screen[(x, 21)].style().fg,
        Some(Color::White),
        "the key speaks white"
    );
    let action = x + "↑/↓ ".chars().count() as u16;
    assert!(
        screen[(action, 21)]
            .style()
            .add_modifier
            .contains(Modifier::DIM),
        "the action recedes dim"
    );

    // And NOTHING else: the toggle and the wheel stay unadvertised —
    // the border row names only the two keys.
    assert!(
        !row.contains("logs") && !row.contains("enter") && !row.contains("select"),
        "the hint is exactly the two legs: {row:?}"
    );
}
