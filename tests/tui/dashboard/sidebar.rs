//! The dashboard sidebar's E2E under a REAL wide pty: the column
//! renders past the width gate (the registry's rows under their own
//! rule), a click SEATS a category and the filter follows — the table
//! narrowing to the seated members, the tree re-rooting over the
//! filtered law, the narrowed rules NAMING the category (the tree's
//! the table's mark verbatim); the
//! pointer's hover wears the cyan `>`/`<` pair while it rests and
//! blanks the moment it moves; the shrink resets the filter to `<no
//! filter>` (an invisible filter is a trap); and an applied config
//! re-fetches the wire, a refresh that removes the seated category
//! resetting with it.

use std::time::Duration;
use std::time::Instant;

use portable_pty::PtySize;

use super::*;

/// The screen row (1-based, the SGR mouse's coordinates) of the line
/// naming `needle` in the WIDE decode — the sidebar rows' own seats.
fn wide_row_of(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    cols: u16,
    needle: &str,
) -> u16 {
    let lines: Vec<String> = screen_text_at(captured, 42, cols)
        .lines()
        .map(String::from)
        .collect();
    let hit = lines
        .iter()
        .position(|line| line.contains(needle))
        .expect("the needle on the wide screen");
    (hit as u16) + 1
}

fn seat_category(
    writer: &mut impl std::io::Write,
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    cols: u16,
    needle: &str,
) {
    let row = wide_row_of(captured, cols, needle);
    click_at(writer, 5, row);
}

/// The named sidebar row's strip — the line's first 19 cells (the
/// column's floored 18 grown across its retired seam's cell at this
/// fixture), trimmed — the carets' law is exact: the seat's bare `>`
/// head, the hover's bookend pair, the rest blank. A substring or a
/// whole line would bless cells the column does not own (the tree
/// half rides the same screen rows).
fn sidebar_line(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    cols: u16,
    needle: &str,
) -> Option<String> {
    screen_text_at(captured, 42, cols)
        .lines()
        .find(|line| line.contains(needle))
        .map(|line| {
            line.chars()
                .take(19)
                .collect::<String>()
                .trim_end()
                .to_string()
        })
}

/// Poll until the named row's line reads exactly `expected` — the
/// carets' arrival AND their departure are whole-line faces.
fn wait_sidebar_line(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    cols: u16,
    needle: &str,
    expected: &str,
) {
    let start = Instant::now();
    loop {
        if sidebar_line(captured, cols, needle).as_deref() == Some(expected) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the {needle:?} row never read {expected:?} at 42×{cols} — \
             screen so far: {:?}",
            screen_text_at(captured, 42, cols),
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Poll until neither REGION (the tree-and-sidebar block above the
/// table's header, the table's rows below it) carries `needle` — the
/// strip's aim label lives above both, so a name that left the WORLD
/// can still ride there (the chrome counts stay global; the strip is
/// chrome).
fn wait_absent(captured: &std::sync::Arc<std::sync::Mutex<Vec<u8>>>, cols: u16, needle: &str) {
    let start = Instant::now();
    loop {
        let screen = screen_text_at(captured, 42, cols);
        let lines: Vec<&str> = screen.lines().collect();
        let tree_start = lines.iter().position(|line| line.contains(" tree "));
        let header = lines.iter().position(|line| line.contains("memory"));
        if let (Some(tree_start), Some(header)) = (tree_start, header) {
            let top = lines[tree_start..header - 1].join("\n");
            let table = lines[header + 1..].join("\n");
            if !top.contains(needle) && !table.contains(needle) {
                return;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the screen still carries {needle:?} at 42×{cols} — screen \
             so far: {screen:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// THE SEAT IS THE FILTER: the column renders the registry past the
/// gate; a click on `web` seats it — the table narrows to `web`'s
/// members, the tree re-roots (the unselected pin's root gone, the
/// inner deps riding where the walk reaches them), the narrowed
/// rules name the category, and the wheel still scrolls the
/// surfaces by position.
#[test]
fn the_sidebar_seats_the_filter_and_the_halves_narrow() {
    let dir = temp_dir("sidebar-seat");
    let socket = dir.join("daemon.sock");
    let config = write_categories_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world alive: the tree speaks three unreferenced roots,
    // name-sorted — the unfiltered face the filter will narrow.
    post_json(&socket, "/pin", r#"{"names":["alpha","beta","solo"]}"#);
    for name in ["alpha", "beta", "solo"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 130, &[], &[]);
    let cols = 130;

    // THE COLUMN: its rule, the default seat, the registry's rows.
    wait_sidebar_line(&captured, cols, "<no filter>", "> <no filter>");
    // The sidebar can arrive before the PTY reader reaches the last root.
    crate::screen::wait_screen_at(&captured, 42, cols, "● solo *");
    let screen = screen_text_at(&captured, 42, cols);
    assert!(
        screen.contains(" categories ")
            && screen.contains("data · 2")
            && screen.contains("web · 2"),
        "the column speaks the registry: {screen:?}"
    );
    // THE RULE'S FACE: the `categories` title renders at its seat —
    // air its only chrome, no cascade retiring it.
    assert!(
        screen.contains("    categories"),
        "the rule names its face: {screen:?}"
    );

    // THE UNFILTERED FACE: three roots, the full table.
    assert!(
        screen.contains("● alpha *") && screen.contains("● beta *") && screen.contains("● solo *"),
        "the unfiltered tree: {screen:?}"
    );

    let mut writer = master.take_writer().expect("take the pty writer");

    // THE SEAT: a click on `web` — the caret moves, the filter
    // follows at once (no Enter step): the table narrows to `web`'s
    // members, the tree roots only the selected, the narrowed rules
    // name the category (the tree's the table's mark verbatim).
    seat_category(&mut writer, &captured, cols, "web · 2");
    wait_sidebar_line(&captured, cols, "web · 2", "> web · 2");
    wait_screen_at(&captured, 42, cols, "processes · web");
    wait_screen_at(&captured, 42, cols, "tree · web");
    wait_absent(&captured, cols, "alpha");
    let screen = screen_text_at(&captured, 42, cols);
    assert!(
        screen.contains("● beta *") && screen.contains("● solo *"),
        "the tree roots only the selected: {screen:?}"
    );
    assert!(
        screen.contains(" categories "),
        "the column stands behind the filter: {screen:?}"
    );

    // THE WHEEL'S ROUTING: a notch over the tree body scrolls the
    // tree (the sidebar's rect routed first); the seat holds.
    let tree_row = wide_row_of(&captured, cols, "● beta *");
    wheel_at(&mut writer, 60, tree_row + 2, true);
    wait_sidebar_line(&captured, cols, "web · 2", "> web · 2");

    // THE HOVER'S CARETS: motion over `data` — the cyan `>` and `<`
    // bookend while the pointer rests (the seat's own `>` unmoved);
    // motion away — blank cells again. Pure sight: no seat moves, no
    // scroll drags.
    let data_row = wide_row_of(&captured, cols, "data · 2");
    move_at(&mut writer, 5, data_row);
    wait_sidebar_line(&captured, cols, "data · 2", "> data · 2 <");
    wait_sidebar_line(&captured, cols, "web · 2", "> web · 2");
    move_at(&mut writer, 60, data_row);
    wait_sidebar_line(&captured, cols, "data · 2", "  data · 2");

    // THE SEAT BACK: a click on `<no filter>` — the whole world
    // returns, the rule runs bare again.
    seat_category(&mut writer, &captured, cols, "<no filter>");
    wait_sidebar_line(&captured, cols, "<no filter>", "> <no filter>");
    wait_screen_at(&captured, 42, cols, "● alpha *");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE SHRINK LAW: crossing below the width gate resets the filter to
/// `<no filter>` — the world returns whole (a filter the operator can
/// neither see nor clear must not stand); crossing back up re-renders
/// the column at the default seat.
#[test]
fn the_shrink_resets_the_filter_and_the_regrow_renders_the_default_seat() {
    let dir = temp_dir("sidebar-shrink");
    let socket = dir.join("daemon.sock");
    let config = write_categories_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    post_json(&socket, "/pin", r#"{"names":["alpha","beta","solo"]}"#);
    for name in ["alpha", "beta", "solo"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 130, &[], &[]);
    wait_sidebar_line(&captured, 130, "<no filter>", "> <no filter>");
    let mut writer = master.take_writer().expect("take the pty writer");

    // Seat `data`: alpha and beta selected, solo filtered out — the
    // narrowed rules name the category, both halves.
    seat_category(&mut writer, &captured, 130, "data · 2");
    wait_screen_at(&captured, 42, 130, "processes · data");
    wait_screen_at(&captured, 42, 130, "tree · data");
    wait_absent(&captured, 130, "solo");

    // THE SHRINK: below the gate the column is gone — and the filter
    // with it: solo's rows return, the narrowed halves' marks
    // retired. (The resize keeps the window tall — a 24-row shrink
    // would cross the collapse gate and the face would have no body
    // to prove the reset with.)
    master
        .resize(PtySize {
            rows: 42,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("shrink the glass");
    wait_screen_at(&captured, 42, 80, "● solo *");
    wait_screen_gone_at(&captured, 42, 80, " categories ");
    let screen = screen_text_at(&captured, 42, 80);
    assert!(
        !screen.contains("processes ·") && !screen.contains("tree ·"),
        "the narrowed halves' marks retired with the seat: {screen:?}"
    );

    // THE REGROW: the column returns at the default seat — `<no
    // filter>` wears the caret, nothing selected.
    master
        .resize(PtySize {
            rows: 42,
            cols: 130,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("widen the glass");
    wait_screen_at(&captured, 42, 130, " categories ");
    wait_sidebar_line(&captured, 130, "<no filter>", "> <no filter>");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE APPLY REFRESHES THE WIRE: an applied config that re-cuts the
/// registry re-fetches the column's rows — and a refresh that removes
/// the seated category resets the filter to `<no filter>` (the stale
/// seat is the trap); the survivors keep their counts honest.
#[test]
fn the_apply_refreshes_the_column_and_a_vanished_seat_resets() {
    let dir = temp_dir("sidebar-apply");
    let socket = dir.join("daemon.sock");
    let config = write_categories_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    post_json(&socket, "/pin", r#"{"names":["alpha","beta","solo"]}"#);
    for name in ["alpha", "beta", "solo"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 130, &[], &[]);
    wait_sidebar_line(&captured, 130, "<no filter>", "> <no filter>");
    let mut writer = master.take_writer().expect("take the pty writer");

    // Seat `web`: alpha filtered out.
    seat_category(&mut writer, &captured, 130, "web · 2");
    wait_screen_at(&captured, 42, 130, "processes · web");
    wait_absent(&captured, 130, "alpha");

    // THE APPLY: the registry re-cuts to `data` alone (solo's
    // membership dropped with it) — the pending gate, then the
    // acknowledge.
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             categories: [data]\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, alpha-verse, --stdout-every, 200]\n\
             \x20   categories: [data]\n\
             \x20 - name: beta\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, beta-verse, --stdout-every, 200]\n\
             \x20   categories: [data]\n\
             \x20 - name: solo\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, solo-verse, --stdout-every, 200]\n",
            socket.display()
        ),
    )
    .expect("rewrite the config");
    wait_screen_at(&captured, 42, 130, "config change pending");
    writer.write_all(b"a").expect("type a into the window");
    wait_screen_gated_at(&captured, 42, 130, "config applied");

    // THE REFRESH: the column re-rendered from the fresh wire — `web`
    // gone, the seat's category with it, the filter reset to `<no
    // filter>`: alpha's rows return, `data`'s count re-speaks.
    wait_screen_gone_at(&captured, 42, 130, "web · 2");
    wait_sidebar_line(&captured, 130, "<no filter>", "> <no filter>");
    wait_screen_at(&captured, 42, 130, "● alpha *");
    let screen = screen_text_at(&captured, 42, 130);
    assert!(
        screen.contains("data · 2") && !screen.contains("processes · web"),
        "the fresh registry spoke, the stale mark gone: {screen:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE QUICK VERBS: the column focused over a real seat, `p` asks its
/// confirm glass (`pin "web"?`) and the confirm row fires the QUIET
/// walk — every member of the seated category flips its pin mark, no
/// progress dialog — and `P` asks `unpin "web"?` the same way; the
/// float speaks `p pin · P unpin` while the verbs can work and
/// empties over `<no filter>`; a non-member keeps its bare face (the
/// aim is the seated category's members alone). The world: alpha
/// pinned at boot, its dependencies holding beta and solo alive and
/// UNPINNED — the marks the verbs flip are the verbs' own.
#[test]
fn the_quick_verbs_ask_the_glass_and_pin_the_seated_category() {
    let dir = temp_dir("sidebar-verbs");
    let socket = dir.join("daemon.sock");
    let poltergeist = env!("CARGO_BIN_EXE_poltergeist");
    let config = dir.join("necroproc.yaml");
    std::fs::write(
        &config,
        format!(
            "server:\n  socket: {}\n  rows: 24\n  cols: 80\n  scrollback_capacity: 2MiB\n\n\
             categories: [data, web]\n\n\
             processes:\n\
             \x20 - name: alpha\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, alpha-verse, --stdout-every, 200]\n\
             \x20   categories: [data]\n\
             \x20   depends_on: [beta, solo]\n\
             \x20 - name: beta\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, beta-verse, --stdout-every, 200]\n\
             \x20   categories: [data, web]\n\
             \x20 - name: solo\n\
             \x20   cmd: {poltergeist}\n\
             \x20   args: [--stdout-text, solo-verse, --stdout-every, 200]\n\
             \x20   categories: [web]\n",
            socket.display()
        ),
    )
    .expect("write the temp config");
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The holder pinned — its dependency cascade summons beta and
    // solo, alive and UNPINNED (the dep latch holds them; the marks
    // the verbs flip are the verbs' own).
    post_json(&socket, "/pin", r#"{"names":["alpha"]}"#);
    for name in ["alpha", "beta", "solo"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 130, &[], &[]);
    let cols = 130;
    wait_sidebar_line(&captured, cols, "<no filter>", "> <no filter>");
    let screen = screen_text_at(&captured, 42, cols);
    assert!(
        screen.contains("● alpha *") && !screen.contains("● beta *"),
        "the boot face: the holder pinned, the held bare: {screen:?}"
    );
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE SEAT: a click on `web` seats it AND carries the focus —
    // the float speaks the verbs (they can work now).
    seat_category(&mut writer, &captured, cols, "web · 2");
    wait_sidebar_line(&captured, cols, "web · 2", "> web · 2");
    wait_screen_at(&captured, 42, cols, "processes · web");
    wait_sidebar_line(&captured, cols, "P unpin", "p pin · P unpin");

    // THE PIN'S GLASS: `p` asks the question naming the seated
    // category; the confirm row (the cursor born on cancel — one Up)
    // fires the quiet walk: beta and solo (the members) flip their
    // marks, alpha (no membership) stays bare, no progress dialog.
    writer.write_all(b"p").expect("type p into the window");
    wait_screen_at(&captured, 42, cols, "pin \"web\"?");
    writer
        .write_all(b"\x1b[A")
        .expect("walk up to the confirm row");
    writer.write_all(b"\r").expect("Enter fires the pin");
    wait_screen_at(&captured, 42, cols, "● beta *");
    wait_screen_at(&captured, 42, cols, "● solo *");
    wait_screen_gone_at(&captured, 42, cols, "pin \"web\"?");
    let screen = screen_text_at(&captured, 42, cols);
    assert!(
        !screen.contains("● alpha *"),
        "the aim is the seated category's members alone: {screen:?}"
    );
    assert!(
        screen.contains("p pin · P unpin"),
        "the float stands behind the quiet walk: {screen:?}"
    );

    // THE UNPIN'S GLASS: `P` asks the release question; the confirm
    // releases the category whole — the marks drop, the same
    // glassless quiet.
    writer.write_all(b"P").expect("type P into the window");
    wait_screen_at(&captured, 42, cols, "unpin \"web\"?");
    writer
        .write_all(b"\x1b[A")
        .expect("walk up to the confirm row");
    writer.write_all(b"\r").expect("Enter fires the unpin");
    wait_screen_gone_at(&captured, 42, cols, "● beta *");
    wait_screen_gone_at(&captured, 42, cols, "● solo *");
    wait_screen_gone_at(&captured, 42, cols, "unpin \"web\"?");

    // THE GATE'S FACE: over `<no filter>` the verbs cannot aim — the
    // float empties, and `p` answers nothing (no glass, no marks).
    seat_category(&mut writer, &captured, cols, "<no filter>");
    wait_sidebar_line(&captured, cols, "<no filter>", "> <no filter>");
    wait_screen_gone_at(&captured, 42, cols, "P unpin");
    writer.write_all(b"p").expect("type p into the window");
    std::thread::sleep(Duration::from_millis(300));
    let screen = screen_text_at(&captured, 42, cols);
    assert!(
        !screen.contains("pin \"") && !screen.contains("● beta *"),
        "unmapped over <no filter> — no glass, nothing pinned: {screen:?}"
    );

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}

/// THE FOCUS CYCLE'S ARROWS AND REVERSE GEAR: the column seated (the
/// float speaking — the focus's text-visible needle), Right rides
/// the forward cycle and Left the reverse — the arrows opposite
/// each other exactly as the tab pair is (the crossing proving the
/// two directions apart) — shift-tab walks the inverse beside it,
/// and a click on the footer's `→` glyph (the grouped
/// `tab/←/→ focus` leg's own cell) fires the real dispatch — the
/// synthesized key cycling the focus exactly like the keyboard's.
#[test]
fn the_arrows_cycle_the_focus_and_the_footer_arrow_clicks_forward() {
    let dir = temp_dir("sidebar-cycle");
    let socket = dir.join("daemon.sock");
    let config = write_categories_config(&dir, &socket);
    let mut command = spawn_daemon(&config, &[]);
    let mut daemon = Daemon::spawn(&mut command);
    assert!(wait_for_socket(&socket), "the daemon boots for the window");

    // The world alive: the pins summon the registry's three, the
    // dashboard speaking its tree.
    post_json(&socket, "/pin", r#"{"names":["alpha","beta","solo"]}"#);
    for name in ["alpha", "beta", "solo"] {
        wait_process(&socket, name, |row| row["state"] == "alive");
    }

    let Window {
        mut child,
        captured,
        master,
        reader_thread,
    } = spawn_tui_at(&dir, 42, 130, &[], &[]);
    let cols = 130;
    wait_sidebar_line(&captured, cols, "<no filter>", "> <no filter>");
    let mut writer = master.take_writer().expect("take the pty writer");

    // THE SEAT: a click on `web` — the focus follows the click (the
    // float speaks: the focus's text-visible needle).
    seat_category(&mut writer, &captured, cols, "web · 2");
    wait_sidebar_line(&captured, cols, "web · 2", "> web · 2");
    wait_sidebar_line(&captured, cols, "P unpin", "p pin · P unpin");

    // THE FORWARD CYCLE: Right leaves the column for the tree (the
    // float empties — the hints are the focused face), walks the
    // table, and comes around home to the column.
    writer.write_all(b"\x1b[C").expect("type Right");
    wait_screen_gone_at(&captured, 42, cols, "P unpin");
    writer.write_all(b"\x1b[C").expect("type Right");
    writer.write_all(b"\x1b[C").expect("type Right");
    wait_sidebar_line(&captured, cols, "P unpin", "p pin · P unpin");

    // THE CROSSING: the arrows ride opposite gears — one Left from
    // the column lands the TABLE (the reverse's first stop), one
    // Right climbs straight back (the forward's last). Then the
    // full reverse ring: table → tree → column.
    writer.write_all(b"\x1b[D").expect("type Left");
    wait_screen_gone_at(&captured, 42, cols, "P unpin");
    writer.write_all(b"\x1b[C").expect("type Right");
    wait_sidebar_line(&captured, cols, "P unpin", "p pin · P unpin");
    writer.write_all(b"\x1b[D").expect("type Left");
    writer.write_all(b"\x1b[D").expect("type Left");
    writer.write_all(b"\x1b[D").expect("type Left");
    wait_sidebar_line(&captured, cols, "P unpin", "p pin · P unpin");

    // THE REVERSE GEAR: shift-tab walks the inverse — out through
    // the table and the tree, and back around to the column.
    writer.write_all(b"\x1b[Z").expect("type BackTab");
    wait_screen_gone_at(&captured, 42, cols, "P unpin");
    writer.write_all(b"\x1b[Z").expect("type BackTab");
    writer.write_all(b"\x1b[Z").expect("type BackTab");
    wait_sidebar_line(&captured, cols, "P unpin", "p pin · P unpin");

    // THE FOOTER'S OWN ARROW: a click on the `→` glyph (the grouped
    // `tab/←/→ focus` leg's last cell — the slashes inert between)
    // fires the real dispatch: the synthesized Right cycles the
    // focus off the column, the float empties. (The footer is the
    // screen's last row; the first `→` on it is the focus leg's.)
    let screen = screen_text_at(&captured, 42, cols);
    let footer = screen.lines().last().expect("the footer row");
    let arrow_col = footer.chars().take_while(|&ch| ch != '→').count() as u16 + 1;
    click_at(&mut writer, arrow_col, 42);
    wait_screen_gone_at(&captured, 42, cols, "P unpin");

    writer.write_all(b"q").expect("type q into the window");
    wait_for_exit(&mut child, &captured);
    reader_thread
        .join()
        .expect("the reader thread survives the run");
    let _ = post_json(&socket, "/shutdown", "");
    let _ = daemon.exited();
    drop(daemon);
    std::fs::remove_dir_all(&dir).expect("clean the temp dir");
}
